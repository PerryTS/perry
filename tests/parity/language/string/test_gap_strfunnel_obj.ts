// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family obj: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_assign() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.assign({},{a:s});
  s += "X";
  return () => (h.a);
}
try { R.push(['assign', c_assign()]); } catch (e) { R.push(['assign', () => 'THROW ' + (e && e.message)]); }
function c_fromentries() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.fromEntries([['a',s]]);
  s += "X";
  return () => (h.a);
}
try { R.push(['fromentries', c_fromentries()]); } catch (e) { R.push(['fromentries', () => 'THROW ' + (e && e.message)]); }
function c_defprop() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; Object.defineProperty(h,'a',{value:s,enumerable:true});
  s += "X";
  return () => (h.a);
}
try { R.push(['defprop', c_defprop()]); } catch (e) { R.push(['defprop', () => 'THROW ' + (e && e.message)]); }
function c_reflect_set() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; Reflect.set(h,'a',s);
  s += "X";
  return () => (h.a);
}
try { R.push(['reflect_set', c_reflect_set()]); } catch (e) { R.push(['reflect_set', () => 'THROW ' + (e && e.message)]); }
function c_computed_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h[s]=1;
  s += "X";
  return () => (Object.keys(h)[0]);
}
try { R.push(['computed_key', c_computed_key()]); } catch (e) { R.push(['computed_key', () => 'THROW ' + (e && e.message)]); }
function c_defprop_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; Object.defineProperty(h,s,{value:1,enumerable:true});
  s += "X";
  return () => (Object.keys(h)[0]);
}
try { R.push(['defprop_key', c_defprop_key()]); } catch (e) { R.push(['defprop_key', () => 'THROW ' + (e && e.message)]); }
function c_literal_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={[s]:1};
  s += "X";
  return () => (Object.keys(h)[0]);
}
try { R.push(['literal_key', c_literal_key()]); } catch (e) { R.push(['literal_key', () => 'THROW ' + (e && e.message)]); }
function c_spread() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const src={a:s}; const h={...src};
  s += "X";
  return () => (h.a);
}
try { R.push(['spread', c_spread()]); } catch (e) { R.push(['spread', () => 'THROW ' + (e && e.message)]); }
function c_string_wrapper() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new String(s);
  s += "X";
  return () => (h.valueOf());
}
try { R.push(['string_wrapper', c_string_wrapper()]); } catch (e) { R.push(['string_wrapper', () => 'THROW ' + (e && e.message)]); }
function c_object_wrap() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object(s);
  s += "X";
  return () => (h.valueOf());
}
try { R.push(['object_wrap', c_object_wrap()]); } catch (e) { R.push(['object_wrap', () => 'THROW ' + (e && e.message)]); }
function c_symbol_desc() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Symbol(s);
  s += "X";
  return () => (h.description);
}
try { R.push(['symbol_desc', c_symbol_desc()]); } catch (e) { R.push(['symbol_desc', () => 'THROW ' + (e && e.message)]); }
function c_symbol_for() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Symbol.for(s);
  s += "X";
  return () => (Symbol.keyFor(h));
}
try { R.push(['symbol_for', c_symbol_for()]); } catch (e) { R.push(['symbol_for', () => 'THROW ' + (e && e.message)]); }
function c_proxy_set() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Proxy({}, {}); h.a=s;
  s += "X";
  return () => (h.a);
}
try { R.push(['proxy_set', c_proxy_set()]); } catch (e) { R.push(['proxy_set', () => 'THROW ' + (e && e.message)]); }
function c_setter_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let v; const h={set a(x){v=x}}; h.a=s;
  s += "X";
  return () => (v);
}
try { R.push(['setter_arg', c_setter_arg()]); } catch (e) { R.push(['setter_arg', () => 'THROW ' + (e && e.message)]); }
function c_class_field() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  class K{constructor(x){this.f=x}} const h=new K(s);
  s += "X";
  return () => (h.f);
}
try { R.push(['class_field', c_class_field()]); } catch (e) { R.push(['class_field', () => 'THROW ' + (e && e.message)]); }
function c_defineprops() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.defineProperties({}, {a:{value:s}});
  s += "X";
  return () => (h.a);
}
try { R.push(['defineprops', c_defineprops()]); } catch (e) { R.push(['defineprops', () => 'THROW ' + (e && e.message)]); }
function c_create_props() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.create(null,{a:{value:s,enumerable:true}});
  s += "X";
  return () => (h.a);
}
try { R.push(['create_props', c_create_props()]); } catch (e) { R.push(['create_props', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
