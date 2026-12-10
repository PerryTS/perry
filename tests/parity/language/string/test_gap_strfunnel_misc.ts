// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family misc: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_json_reviver() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=JSON.parse('{"a":1}', (k,v)=>k==='a'?s:v);
  s += "X";
  return () => (h.a);
}
try { R.push(['json_reviver', c_json_reviver()]); } catch (e) { R.push(['json_reviver', () => 'THROW ' + (e && e.message)]); }
function c_json_reviver_val() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let seen; const h=JSON.parse('[1]', function(k,v){ if(k==='0') this.q=s; return v;});
  s += "X";
  return () => (h.q);
}
try { R.push(['json_reviver_val', c_json_reviver_val()]); } catch (e) { R.push(['json_reviver_val', () => 'THROW ' + (e && e.message)]); }
function c_usp_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new URLSearchParams(); h.append('k',s);
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['usp_append', c_usp_append()]); } catch (e) { R.push(['usp_append', () => 'THROW ' + (e && e.message)]); }
function c_usp_set() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new URLSearchParams(); h.set('k',s);
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['usp_set', c_usp_set()]); } catch (e) { R.push(['usp_set', () => 'THROW ' + (e && e.message)]); }
function c_usp_ctor_obj() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new URLSearchParams({k:s});
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['usp_ctor_obj', c_usp_ctor_obj()]); } catch (e) { R.push(['usp_ctor_obj', () => 'THROW ' + (e && e.message)]); }
function c_url_hash() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new URL('http://a/'); h.hash=s;
  s += "X";
  return () => (h.hash);
}
try { R.push(['url_hash', c_url_hash()]); } catch (e) { R.push(['url_hash', () => 'THROW ' + (e && e.message)]); }
function c_textenc() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new TextEncoder().encode(s);
  s += "X";
  return () => (new TextDecoder().decode(h));
}
try { R.push(['textenc', c_textenc()]); } catch (e) { R.push(['textenc', () => 'THROW ' + (e && e.message)]); }
function c_buffer_from() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Buffer.from(s);
  s += "X";
  return () => (h.toString());
}
try { R.push(['buffer_from', c_buffer_from()]); } catch (e) { R.push(['buffer_from', () => 'THROW ' + (e && e.message)]); }
function c_bind() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=function(a){return a}.bind(null,s);
  s += "X";
  return () => (h());
}
try { R.push(['bind', c_bind()]); } catch (e) { R.push(['bind', () => 'THROW ' + (e && e.message)]); }
function c_closure_capture() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(()=>{const t=s; return ()=>t})();
  s += "X";
  return () => (h());
}
try { R.push(['closure_capture', c_closure_capture()]); } catch (e) { R.push(['closure_capture', () => 'THROW ' + (e && e.message)]); }
function c_date_str() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Date(0); h.label=s;
  s += "X";
  return () => (h.label);
}
try { R.push(['date_str', c_date_str()]); } catch (e) { R.push(['date_str', () => 'THROW ' + (e && e.message)]); }
function c_weakref_frg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let held; const h=new FinalizationRegistry(()=>{}); const o={}; h.register(o,s); held=o;
  s += "X";
  return () => ('ok');
}
try { R.push(['weakref_frg', c_weakref_frg()]); } catch (e) { R.push(['weakref_frg', () => 'THROW ' + (e && e.message)]); }
function c_iterator_from() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Iterator.from([s]);
  s += "X";
  return () => (h.next().value);
}
try { R.push(['iterator_from', c_iterator_from()]); } catch (e) { R.push(['iterator_from', () => 'THROW ' + (e && e.message)]); }
function c_string_raw() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=String.raw({raw:[s]});
  s += "X";
  return () => (h);
}
try { R.push(['string_raw', c_string_raw()]); } catch (e) { R.push(['string_raw', () => 'THROW ' + (e && e.message)]); }
function c_sort_cmp() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[s,'a'].sort();
  s += "X";
  return () => (h[1]);
}
try { R.push(['sort_cmp', c_sort_cmp()]); } catch (e) { R.push(['sort_cmp', () => 'THROW ' + (e && e.message)]); }
function c_struct_clone() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=structuredClone({a:s});
  s += "X";
  return () => (h.a);
}
try { R.push(['struct_clone', c_struct_clone()]); } catch (e) { R.push(['struct_clone', () => 'THROW ' + (e && e.message)]); }
function c_func_arg_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function f(p){ p+='Q'; return p.length } const h=f(s);
  s += "X";
  return () => ([h, s]);
}
try { R.push(['func_arg_append', c_func_arg_append()]); } catch (e) { R.push(['func_arg_append', () => 'THROW ' + (e && e.message)]); }
function c_args_obj() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function f(){ return arguments } const h=f(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['args_obj', c_args_obj()]); } catch (e) { R.push(['args_obj', () => 'THROW ' + (e && e.message)]); }
function c_rest() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function f(...r){ return r } const h=f(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['rest', c_rest()]); } catch (e) { R.push(['rest', () => 'THROW ' + (e && e.message)]); }
function c_default_param() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function f(p=s){ return ()=>p } const h=f();
  s += "X";
  return () => (h());
}
try { R.push(['default_param', c_default_param()]); } catch (e) { R.push(['default_param', () => 'THROW ' + (e && e.message)]); }
function c_gen_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function* g(p){ yield p } const h=g(s);
  s += "X";
  return () => (h.next().value);
}
try { R.push(['gen_arg', c_gen_arg()]); } catch (e) { R.push(['gen_arg', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
