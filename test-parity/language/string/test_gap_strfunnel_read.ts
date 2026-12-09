// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family read: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_cmp_then_hold() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let n=0; if(s!=='') n++; if(s==='q') n++; const h=[s];
  s += "X";
  return () => (h[0]);
}
try { R.push(['cmp_then_hold', c_cmp_then_hold()]); } catch (e) { R.push(['cmp_then_hold', () => 'THROW ' + (e && e.message)]); }
function c_cmp_arg_escape() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const keep=[]; function f(x){keep.push(x); return ''} const b=(s===f(s)); const h=0;
  s += "X";
  return () => (keep[0]);
}
try { R.push(['cmp_arg_escape', c_cmp_arg_escape()]); } catch (e) { R.push(['cmp_arg_escape', () => 'THROW ' + (e && e.message)]); }
function c_cmp_rel_escape() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const keep=[]; const b=(s<(keep.push(s),'z')); const h=0;
  s += "X";
  return () => (keep[0]);
}
try { R.push(['cmp_rel_escape', c_cmp_rel_escape()]); } catch (e) { R.push(['cmp_rel_escape', () => 'THROW ' + (e && e.message)]); }
function c_cmp_loose_obj() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const keep=[]; const o={valueOf(){keep.push(s); return 1}}; const b=(s==o); const h=0;
  s += "X";
  return () => (keep[0]);
}
try { R.push(['cmp_loose_obj', c_cmp_loose_obj()]); } catch (e) { R.push(['cmp_loose_obj', () => 'THROW ' + (e && e.message)]); }
function c_truthy_or_value() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=(s||'z'); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['truthy_or_value', c_truthy_or_value()]); } catch (e) { R.push(['truthy_or_value', () => 'THROW ' + (e && e.message)]); }
function c_truthy_and_value() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=(s&&s); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['truthy_and_value', c_truthy_and_value()]); } catch (e) { R.push(['truthy_and_value', () => 'THROW ' + (e && e.message)]); }
function c_truthy_not_then_hold() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let n=!s; if(!s) n=1; const h=[s];
  s += "X";
  return () => (h[0]);
}
try { R.push(['truthy_not_then_hold', c_truthy_not_then_hold()]); } catch (e) { R.push(['truthy_not_then_hold', () => 'THROW ' + (e && e.message)]); }
function c_ternary_value() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=(s?s:''); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['ternary_value', c_ternary_value()]); } catch (e) { R.push(['ternary_value', () => 'THROW ' + (e && e.message)]); }
function c_while_test() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let k=0; while(s && k<1) k++; let t=s; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['while_test', c_while_test()]); } catch (e) { R.push(['while_test', () => 'THROW ' + (e && e.message)]); }
function c_method_free_then_hold() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let n=s.indexOf('a')+s.lastIndexOf('b')+s.charCodeAt(0)+s.codePointAt(1)+(s.endsWith('b')?1:0)+(s.startsWith('a')?1:0)+(s.includes('ba')?1:0)+s.localeCompare('a'); let t=s; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['method_free_then_hold', c_method_free_then_hold()]); } catch (e) { R.push(['method_free_then_hold', () => 'THROW ' + (e && e.message)]); }
function c_method_free_arg_self() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const n=s.indexOf(s); const m='ab'.indexOf(s); const keep=[]; s.includes((keep.push(s),'a')); const h=0;
  s += "X";
  return () => (keep[0]);
}
try { R.push(['method_free_arg_self', c_method_free_arg_self()]); } catch (e) { R.push(['method_free_arg_self', () => 'THROW ' + (e && e.message)]); }
function c_method_ident() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.slice(0); let u=s.at(0); const h=()=>t+u;
  s += "X";
  return () => (h());
}
try { R.push(['method_ident', c_method_ident()]); } catch (e) { R.push(['method_ident', () => 'THROW ' + (e && e.message)]); }
function c_seq_value() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=(0, s+='Q'); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['seq_value', c_seq_value()]); } catch (e) { R.push(['seq_value', () => 'THROW ' + (e && e.message)]); }
function c_seq_stmt_then_hold() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  (s+='Q', 0); let t=s; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['seq_stmt_then_hold', c_seq_stmt_then_hold()]); } catch (e) { R.push(['seq_stmt_then_hold', () => 'THROW ' + (e && e.message)]); }
function c_for_update_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  for(let j=0;j<2;j++, s+='Q'){} let t=s; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['for_update_append', c_for_update_append()]); } catch (e) { R.push(['for_update_append', () => 'THROW ' + (e && e.message)]); }
function c_arrow_concise_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const add=x=>(s+=x); let t=add('Q'); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['arrow_concise_append', c_arrow_concise_append()]); } catch (e) { R.push(['arrow_concise_append', () => 'THROW ' + (e && e.message)]); }
function c_stmt_append_then_hold() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  s+='Q'; s+='R'; let t=s; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['stmt_append_then_hold', c_stmt_append_then_hold()]); } catch (e) { R.push(['stmt_append_then_hold', () => 'THROW ' + (e && e.message)]); }
function c_class_getter() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  class G { get g(){ return s } } let t=new G().g; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['class_getter', c_class_getter()]); } catch (e) { R.push(['class_getter', () => 'THROW ' + (e && e.message)]); }
function c_define_getter() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const f=()=>s; const o={}; Object.defineProperty(o,'g',{get:f}); let t=o.g; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['define_getter', c_define_getter()]); } catch (e) { R.push(['define_getter', () => 'THROW ' + (e && e.message)]); }
function c_getter_twice() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const o={get g(){ return s }}; let t=o.g; let u=o.g; const h=()=>t+u;
  s += "X";
  return () => (h());
}
try { R.push(['getter_twice', c_getter_twice()]); } catch (e) { R.push(['getter_twice', () => 'THROW ' + (e && e.message)]); }
function c_length_then_hold() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let n=s.length; if(s.length>2) n++; const h=[s];
  s += "X";
  return () => (h[0]);
}
try { R.push(['length_then_hold', c_length_then_hold()]); } catch (e) { R.push(['length_then_hold', () => 'THROW ' + (e && e.message)]); }
function c_cmp_call_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const g=()=>{s+='Y'; return s}; const h=(s===g());
  s += "X";
  return () => (h);
}
try { R.push(['cmp_call_append', c_cmp_call_append()]); } catch (e) { R.push(['cmp_call_append', () => 'THROW ' + (e && e.message)]); }
function c_cmp_loose_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const o={valueOf(){s+='Y'; return s}}; const h=(s==o);
  s += "X";
  return () => (h);
}
try { R.push(['cmp_loose_append', c_cmp_loose_append()]); } catch (e) { R.push(['cmp_loose_append', () => 'THROW ' + (e && e.message)]); }
function c_cmp_rel_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const o={valueOf(){s+='Y'; return s}}; const h=(s<o);
  s += "X";
  return () => (h);
}
try { R.push(['cmp_rel_append', c_cmp_rel_append()]); } catch (e) { R.push(['cmp_rel_append', () => 'THROW ' + (e && e.message)]); }
function c_method_arg_call_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const g=()=>{s+='Y'; return 'Y'}; const h=s.endsWith(g());
  s += "X";
  return () => (h);
}
try { R.push(['method_arg_call_append', c_method_arg_call_append()]); } catch (e) { R.push(['method_arg_call_append', () => 'THROW ' + (e && e.message)]); }
function c_method_arg_coerce_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.endsWith({toString(){s+='Y'; return 'Y'}});
  s += "X";
  return () => (h);
}
try { R.push(['method_arg_coerce_append', c_method_arg_coerce_append()]); } catch (e) { R.push(['method_arg_coerce_append', () => 'THROW ' + (e && e.message)]); }
function c_charcode_arg_call_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const g=()=>{s+='Y'; return 1}; const h=s.charCodeAt(s.length-g());
  s += "X";
  return () => (h);
}
try { R.push(['charcode_arg_call_append', c_charcode_arg_call_append()]); } catch (e) { R.push(['charcode_arg_call_append', () => 'THROW ' + (e && e.message)]); }
function c_method_arg_append_plain() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.indexOf((s+='Y','Y'))+s.charCodeAt(s.length-1);
  s += "X";
  return () => (h);
}
try { R.push(['method_arg_append_plain', c_method_arg_append_plain()]); } catch (e) { R.push(['method_arg_append_plain', () => 'THROW ' + (e && e.message)]); }
function c_cmp_bind_escape() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t; const b=(s===(t=s,'q')); const h=0;
  s += "X";
  return () => (t);
}
try { R.push(['cmp_bind_escape', c_cmp_bind_escape()]); } catch (e) { R.push(['cmp_bind_escape', () => 'THROW ' + (e && e.message)]); }
function c_cmp_param_escape() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let g; function cap(x){ g=()=>x; return 'q' } const b=(s===cap(s)); const h=0;
  s += "X";
  return () => (g());
}
try { R.push(['cmp_param_escape', c_cmp_param_escape()]); } catch (e) { R.push(['cmp_param_escape', () => 'THROW ' + (e && e.message)]); }
function c_cmp_append_plain() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(s===(s+='Y'));
  s += "X";
  return () => (h);
}
try { R.push(['cmp_append_plain', c_cmp_append_plain()]); } catch (e) { R.push(['cmp_append_plain', () => 'THROW ' + (e && e.message)]); }
function c_method_len_arg_plain() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.charCodeAt(s.length-1)+s.indexOf('b', s.length-3)+(s.endsWith('b')?1:0);
  s += "X";
  return () => (h);
}
try { R.push(['method_len_arg_plain', c_method_len_arg_plain()]); } catch (e) { R.push(['method_len_arg_plain', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
