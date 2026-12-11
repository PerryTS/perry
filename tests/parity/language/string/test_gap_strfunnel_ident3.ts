// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family ident3: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_structclone() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=structuredClone(s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['structclone', c_structclone()]); } catch (e) { R.push(['structclone', () => 'THROW ' + (e && e.message)]); }
function c_fn_call() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=(function(x){return x}).call(null,s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['fn_call', c_fn_call()]); } catch (e) { R.push(['fn_call', () => 'THROW ' + (e && e.message)]); }
function c_reflect_apply() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=Reflect.apply(function(x){return x},null,[s]); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['reflect_apply', c_reflect_apply()]); } catch (e) { R.push(['reflect_apply', () => 'THROW ' + (e && e.message)]); }
function c_reduceright() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[1].reduceRight((a)=>a,s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['reduceright', c_reduceright()]); } catch (e) { R.push(['reduceright', () => 'THROW ' + (e && e.message)]); }
function c_tostring_call() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=String.prototype.toString.call(s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['tostring_call', c_tostring_call()]); } catch (e) { R.push(['tostring_call', () => 'THROW ' + (e && e.message)]); }
function c_valueof_call() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=String.prototype.valueOf.call(s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['valueof_call', c_valueof_call()]); } catch (e) { R.push(['valueof_call', () => 'THROW ' + (e && e.message)]); }
function c_tolocalestring() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toLocaleString(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['tolocalestring', c_tolocalestring()]); } catch (e) { R.push(['tolocalestring', () => 'THROW ' + (e && e.message)]); }
function c_global_string() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=globalThis.String(s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['global_string', c_global_string()]); } catch (e) { R.push(['global_string', () => 'THROW ' + (e && e.message)]); }
function c_concat_2empty() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.concat('',''); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['concat_2empty', c_concat_2empty()]); } catch (e) { R.push(['concat_2empty', () => 'THROW ' + (e && e.message)]); }
function c_wrapper_tostring() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=new String(s).toString(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['wrapper_tostring', c_wrapper_tostring()]); } catch (e) { R.push(['wrapper_tostring', () => 'THROW ' + (e && e.message)]); }
function c_template_2() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=`${s}${''}`; h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['template_2', c_template_2()]); } catch (e) { R.push(['template_2', () => 'THROW ' + (e && e.message)]); }
function c_find() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[s].find(()=>true); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['find', c_find()]); } catch (e) { R.push(['find', () => 'THROW ' + (e && e.message)]); }
function c_pop() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[s].pop(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['pop', c_pop()]); } catch (e) { R.push(['pop', () => 'THROW ' + (e && e.message)]); }
function c_at() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[s].at(0); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['at', c_at()]); } catch (e) { R.push(['at', () => 'THROW ' + (e && e.message)]); }
function c_obj_valueof() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=Object(s).valueOf(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['obj_valueof', c_obj_valueof()]); } catch (e) { R.push(['obj_valueof', () => 'THROW ' + (e && e.message)]); }
function c_str_iter_join() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[...[s]].join(''); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['str_iter_join', c_str_iter_join()]); } catch (e) { R.push(['str_iter_join', () => 'THROW ' + (e && e.message)]); }
function c_array_join_sep() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[s].join(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['array_join_sep', c_array_join_sep()]); } catch (e) { R.push(['array_join_sep', () => 'THROW ' + (e && e.message)]); }
function c_tostr_method() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toString(10); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['tostr_method', c_tostr_method()]); } catch (e) { R.push(['tostr_method', () => 'THROW ' + (e && e.message)]); }
function c_json_stringify_parse() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=JSON.parse(JSON.stringify([s]))[0]; h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['json_stringify_parse', c_json_stringify_parse()]); } catch (e) { R.push(['json_stringify_parse', () => 'THROW ' + (e && e.message)]); }
function c_map_get_ret() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=new Map([['k',s]]).get('k'); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['map_get_ret', c_map_get_ret()]); } catch (e) { R.push(['map_get_ret', () => 'THROW ' + (e && e.message)]); }
function c_nullish() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=(null ?? s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['nullish', c_nullish()]); } catch (e) { R.push(['nullish', () => 'THROW ' + (e && e.message)]); }
function c_cond_call() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=(Math.random()>2?'z':s.toString()); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['cond_call', c_cond_call()]); } catch (e) { R.push(['cond_call', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
